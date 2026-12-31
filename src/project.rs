use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Default)]
pub struct DepSpec {
    pub path: Option<String>,
    pub git: Option<String>,
    pub tag: Option<String>,
    pub url: Option<String>,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LockEntry {
    pub name: String,
    pub source: String,
    pub tag: Option<String>,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct ZhengManifest {
    pub name: String,
    pub version: String,
    pub entry: String,
    pub doctype: String,
    pub extensions: Vec<String>,
    pub dependencies: HashMap<String, PathBuf>,
    pub dep_specs: HashMap<String, DepSpec>,
    pub root_dir: PathBuf,
}

impl Default for ZhengManifest {
    fn default() -> Self {
        Self {
            name: "app".to_string(),
            version: "0.1.0".to_string(),
            entry: "main.bag".to_string(),
            doctype: "app.windows".to_string(),
            extensions: Vec::new(),
            dependencies: HashMap::new(),
            dep_specs: HashMap::new(),
            root_dir: PathBuf::from("."),
        }
    }
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
        && t.len() >= 2
    {
        return t[1..t.len() - 1].to_string();
    }
    t.to_string()
}

fn parse_dep_spec(val: &str) -> DepSpec {
    let t = val.trim();
    if t.starts_with('{') && t.ends_with('}') {
        let mut spec = DepSpec::default();
        let inner = &t[1..t.len() - 1];
        for part in inner.split(',') {
            let Some((k, v)) = part.split_once('=') else {
                continue;
            };
            let kk = k.trim();
            let vv = unquote(v);
            match kk {
                "path" => spec.path = Some(vv),
                "git" => spec.git = Some(vv),
                "tag" => spec.tag = Some(vv),
                "url" => spec.url = Some(vv),
                "sha256" => spec.sha256 = Some(vv),
                _ => {}
            }
        }
        return spec;
    }
    DepSpec {
        path: Some(unquote(t)),
        ..DepSpec::default()
    }
}

fn format_dep_spec(spec: &DepSpec) -> String {
    let mut parts = Vec::new();
    if let Some(ref p) = spec.path {
        parts.push(format!("path = \"{p}\""));
    }
    if let Some(ref g) = spec.git {
        parts.push(format!("git = \"{g}\""));
    }
    if let Some(ref t) = spec.tag {
        parts.push(format!("tag = \"{t}\""));
    }
    if let Some(ref u) = spec.url {
        parts.push(format!("url = \"{u}\""));
    }
    if let Some(ref h) = spec.sha256 {
        parts.push(format!("sha256 = \"{h}\""));
    }
    if parts.len() == 1 && spec.path.is_some() {
        format!("\"{}\"", spec.path.as_deref().unwrap_or(""))
    } else {
        format!("{{ {} }}", parts.join(", "))
    }
}

/// Pure-Rust FIPS 180-4 SHA-256 (zero external crates).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

fn collect_zg_files(root: &Path, cur: &Path, acc: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(cur) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() {
            collect_zg_files(root, &p, acc);
        } else if p.extension().and_then(|e| e.to_str()) == Some("bag") {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            acc.push((rel, p));
        }
    }
}

pub fn hash_path_deterministic(target: &Path) -> Result<String, String> {
    if target.is_file() {
        let bytes = fs::read(target).map_err(|e| format!("Failed to read '{}': {e}", target.display()))?;
        return Ok(sha256_hex(&bytes));
    }
    if target.is_dir() {
        let mut files = Vec::new();
        collect_zg_files(target, target, &mut files);
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut buf = Vec::new();
        for (rel, path) in files {
            buf.extend_from_slice(rel.as_bytes());
            buf.push(0);
            let bytes = fs::read(&path).map_err(|e| format!("Failed to read '{}': {e}", path.display()))?;
            buf.extend_from_slice(&bytes);
            buf.push(0);
        }
        return Ok(sha256_hex(&buf));
    }
    Err(format!("Package path not found: '{}'", target.display()))
}

pub fn load_lockfile(dir: &Path) -> Result<Vec<LockEntry>, String> {
    let path = dir.join("braiter.lock");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("Failed to read '{}': {e}", path.display()))?;
    let mut entries = Vec::new();
    let mut cur: Option<LockEntry> = None;
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t == "[[package]]" {
            if let Some(e) = cur.take() {
                entries.push(e);
            }
            cur = Some(LockEntry {
                name: String::new(),
                source: String::new(),
                tag: None,
                sha256: String::new(),
            });
            continue;
        }
        if let (Some(e), Some((k, v))) = (cur.as_mut(), t.split_once('=')) {
            let kk = k.trim();
            let vv = unquote(v);
            match kk {
                "name" => e.name = vv,
                "source" => e.source = vv,
                "tag" => e.tag = Some(vv),
                "sha256" => e.sha256 = vv,
                _ => {}
            }
        }
    }
    if let Some(e) = cur {
        entries.push(e);
    }
    Ok(entries)
}

pub fn save_lockfile(dir: &Path, entries: &[LockEntry]) -> Result<(), String> {
    let mut sorted = entries.to_vec();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = String::from("# Auto-generated by braiter install — DO NOT EDIT\n");
    for e in sorted {
        out.push_str("\n[[package]]\n");
        out.push_str(&format!("name = \"{}\"\n", e.name));
        out.push_str(&format!("source = \"{}\"\n", e.source));
        if let Some(ref t) = e.tag {
            out.push_str(&format!("tag = \"{t}\"\n"));
        }
        out.push_str(&format!("sha256 = \"{}\"\n", e.sha256));
    }
    let path = dir.join("braiter.lock");
    fs::write(&path, out).map_err(|e| format!("Failed to write '{}': {e}", path.display()))
}

pub fn load_manifest(dir: &Path) -> Result<Option<ZhengManifest>, String> {
    let path = dir.join("braiter.toml");
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read '{}': {e}", path.display()))?;
    let mut m = ZhengManifest {
        root_dir: dir.to_path_buf(),
        ..ZhengManifest::default()
    };
    let mut section = String::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed[1..trimmed.len() - 1].trim().to_string();
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            return Err(format!("braiter.toml:{}: invalid line '{}'", idx + 1, trimmed));
        };
        let key = k.trim();
        let val = v.trim();
        match section.as_str() {
            "package" => match key {
                "name" => m.name = unquote(val),
                "version" => m.version = unquote(val),
                "entry" => m.entry = unquote(val),
                "doctype" => m.doctype = unquote(val),
                _ => {}
            },
            "extensions" => {
                if key == "enable" && val.starts_with('[') && val.ends_with(']') {
                    m.extensions = val[1..val.len() - 1]
                        .split(',')
                        .map(unquote)
                        .filter(|s| !s.is_empty())
                        .collect();
                }
            }
            "dependencies" => {
                let spec = parse_dep_spec(val);
                let resolved = if let Some(ref p) = spec.path {
                    dir.join(p)
                } else {
                    dir.join(".braiter").join("packages").join(key)
                };
                m.dependencies.insert(key.to_string(), resolved);
                m.dep_specs.insert(key.to_string(), spec);
            }
            _ => {}
        }
    }
    Ok(Some(m))
}

pub fn save_manifest(m: &ZhengManifest) -> Result<(), String> {
    let mut out = String::new();
    out.push_str("[package]\n");
    out.push_str(&format!("name = \"{}\"\n", m.name));
    out.push_str(&format!("version = \"{}\"\n", m.version));
    out.push_str(&format!("entry = \"{}\"\n", m.entry));
    out.push_str(&format!("doctype = \"{}\"\n", m.doctype));
    out.push_str("\n[extensions]\n");
    let exts: Vec<String> = m.extensions.iter().map(|e| format!("\"{e}\"")).collect();
    out.push_str(&format!("enable = [{}]\n", exts.join(", ")));
    out.push_str("\n[dependencies]\n");
    let mut keys: Vec<&String> = m.dep_specs.keys().collect();
    keys.sort();
    for k in keys {
        let spec = &m.dep_specs[k];
        out.push_str(&format!("{k} = {}\n", format_dep_spec(spec)));
    }
    let path = m.root_dir.join("braiter.toml");
    fs::write(&path, out).map_err(|e| format!("Failed to write '{}': {e}", path.display()))
}

pub fn install_packages(dir: &Path) -> Result<Vec<String>, String> {
    let Some(m) = load_manifest(dir)? else {
        return Err("No braiter.toml found in current directory".to_string());
    };
    let pkg_root = dir.join(".braiter").join("packages");
    fs::create_dir_all(&pkg_root).map_err(|e| format!("Failed to create packages dir: {e}"))?;

    let mut lock_entries = Vec::new();
    let mut installed = Vec::new();
    let mut keys: Vec<String> = m.dep_specs.keys().cloned().collect();
    keys.sort();

    for name in keys {
        let spec = &m.dep_specs[&name];
        let (target_path, source_str) = if let Some(ref p) = spec.path {
            (dir.join(p), format!("path:{p}"))
        } else if let Some(ref git_url) = spec.git {
            let dst = pkg_root.join(&name);
            if !dst.exists() {
                let mut cmd = Command::new("git");
                cmd.arg("clone").arg("--depth").arg("1");
                if let Some(ref tag) = spec.tag {
                    cmd.arg("--branch").arg(tag);
                }
                cmd.arg(git_url).arg(&dst);
                let status = cmd.status().map_err(|e| format!("Failed to invoke git: {e}"))?;
                if !status.success() {
                    return Err(format!("git clone failed for '{name}' ({git_url})"));
                }
            }
            (dst, format!("git:{git_url}"))
        } else if let Some(ref url) = spec.url {
            let dst_dir = pkg_root.join(&name);
            fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;
            let dst_file = if url.ends_with(".bag") {
                dst_dir.join("lib.bag")
            } else {
                dst_dir.join("package.bin")
            };
            if !dst_file.exists() {
                let status = Command::new("curl")
                    .args(["-fsSL", url, "-o"])
                    .arg(&dst_file)
                    .status()
                    .map_err(|e| format!("Failed to invoke curl: {e}"))?;
                if !status.success() {
                    return Err(format!("curl download failed for '{name}' ({url})"));
                }
            }
            (dst_dir, format!("url:{url}"))
        } else {
            return Err(format!("Dependency '{name}' has no path, git, or url"));
        };

        let hash = hash_path_deterministic(&target_path)?;
        if let Some(ref expected) = spec.sha256 {
            if !expected.eq_ignore_ascii_case(&hash) {
                return Err(format!(
                    "SHA256 mismatch for '{name}': expected {expected}, got {hash}"
                ));
            }
        }
        lock_entries.push(LockEntry {
            name: name.clone(),
            source: source_str.clone(),
            tag: spec.tag.clone(),
            sha256: hash.clone(),
        });
        installed.push(format!("{name} ({source_str}) sha256={}", &hash[..12]));
    }

    save_lockfile(dir, &lock_entries)?;
    Ok(installed)
}

pub fn add_package(dir: &Path, name: &str, source: &str, tag: Option<&str>) -> Result<(), String> {
    let mut m = load_manifest(dir)?.unwrap_or_else(|| ZhengManifest {
        root_dir: dir.to_path_buf(),
        ..ZhengManifest::default()
    });
    let spec = if source.starts_with("http://") || source.starts_with("https://") {
        if source.ends_with(".git") {
            DepSpec {
                git: Some(source.to_string()),
                tag: tag.map(|s| s.to_string()),
                ..DepSpec::default()
            }
        } else {
            DepSpec {
                url: Some(source.to_string()),
                ..DepSpec::default()
            }
        }
    } else {
        DepSpec {
            path: Some(source.to_string()),
            ..DepSpec::default()
        }
    };
    m.dep_specs.insert(name.to_string(), spec);
    save_manifest(&m)?;
    let _ = install_packages(dir)?;
    Ok(())
}

pub fn remove_package(dir: &Path, name: &str) -> Result<(), String> {
    let Some(mut m) = load_manifest(dir)? else {
        return Err("No braiter.toml found in current directory".to_string());
    };
    if m.dep_specs.remove(name).is_none() {
        return Err(format!("Dependency '{name}' not found in braiter.toml"));
    }
    let cached = dir.join(".braiter").join("packages").join(name);
    if cached.exists() {
        let _ = fs::remove_dir_all(&cached);
    }
    save_manifest(&m)?;
    let lock: Vec<LockEntry> = load_lockfile(dir)?
        .into_iter()
        .filter(|e| e.name != name)
        .collect();
    save_lockfile(dir, &lock)?;
    Ok(())
}

pub fn list_packages(dir: &Path) -> Result<Vec<String>, String> {
    let lock = load_lockfile(dir)?;
    if !lock.is_empty() {
        return Ok(lock
            .into_iter()
            .map(|e| format!("{} — {} [{}]", e.name, e.source, &e.sha256[..e.sha256.len().min(12)]))
            .collect());
    }
    let Some(m) = load_manifest(dir)? else {
        return Ok(Vec::new());
    };
    let mut keys: Vec<String> = m.dep_specs.keys().cloned().collect();
    keys.sort();
    Ok(keys
        .into_iter()
        .map(|k| format!("{k} — {}", format_dep_spec(&m.dep_specs[&k])))
        .collect())
}

pub fn scaffold_init(dir: &Path, name: &str) -> Result<(), String> {
    fs::create_dir_all(dir.join("modules"))
        .map_err(|e| format!("Failed to create modules dir: {e}"))?;
    fs::create_dir_all(dir.join("tests"))
        .map_err(|e| format!("Failed to create tests dir: {e}"))?;

    let toml_content = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nentry = \"main.bag\"\ndoctype = \"app.windows\"\n\n[extensions]\nenable = []\n\n[dependencies]\n"
    );
    let mod_content = "### 範例工具函式\npub func greet(who: text): text {\n    return \"你好，{who}！\"\n}\n";
    let main_content = format!(
        "<!DOCTYPE app.windows>\nuse \"modules/hello.bag\" as hello\n\nprint(hello.greet(\"{name}\"))\n"
    );
    let test_content = "<!DOCTYPE app.windows>\nuse \"../modules/hello.bag\" as hello\n\nfunc test_greet() {\n    assertEq(hello.greet(\"臻\"), \"你好，臻！\")\n}\n";

    let toml_path = dir.join("braiter.toml");
    if !toml_path.exists() {
        fs::write(&toml_path, toml_content).map_err(|e| e.to_string())?;
    }
    let mod_path = dir.join("modules").join("hello.bag");
    if !mod_path.exists() {
        fs::write(&mod_path, mod_content).map_err(|e| e.to_string())?;
    }
    let main_path = dir.join("main.bag");
    if !main_path.exists() {
        fs::write(&main_path, main_content).map_err(|e| e.to_string())?;
    }
    let test_path = dir.join("tests").join("hello_test.bag");
    if !test_path.exists() {
        fs::write(&test_path, test_content).map_err(|e| e.to_string())?;
    }
    Ok(())
}
