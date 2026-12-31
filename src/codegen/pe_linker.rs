//! Pure-Rust Windows x64 PE32+ (`.exe`) linker for Cranelift COFF objects.
//!
//! Links a single `IMAGE_FILE_MACHINE_AMD64` COFF object produced by
//! [`crate::codegen::cranelift_obj::emit_object`] into a standalone PE32+
//! console executable importing:
//! - `ExitProcess` from `kernel32.dll`
//! - `zeng_rt_*` runtime functions from `braiter_rt.dll`
//! - Standard C math/memory libcalls from `ucrtbase.dll`
//!
//! Zero dependency on Visual Studio Build Tools, MSVC `link.exe`, or MSYS2.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

const IMAGE_BASE: u64 = 0x0000_0001_4000_0000;
const FILE_ALIGNMENT: u32 = 0x200;
const SECTION_ALIGNMENT: u32 = 0x1000;
const INTERNAL_ALIGN: usize = 16;

// COFF machine & section flags
const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
const IMAGE_SCN_CNT_CODE: u32 = 0x0000_0020;
const IMAGE_SCN_CNT_INITIALIZED_DATA: u32 = 0x0000_0040;
const IMAGE_SCN_CNT_UNINITIALIZED_DATA: u32 = 0x0000_0080;
const IMAGE_SCN_LNK_INFO: u32 = 0x0000_0200;
const IMAGE_SCN_LNK_NRELOC_OVFL: u32 = 0x0100_0000;
const IMAGE_SCN_MEM_DISCARDABLE: u32 = 0x0200_0000;
const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

// COFF x64 relocation types
const IMAGE_REL_AMD64_ABSOLUTE: u16 = 0;
const IMAGE_REL_AMD64_ADDR64: u16 = 1;
const IMAGE_REL_AMD64_ADDR32: u16 = 2;
const IMAGE_REL_AMD64_ADDR32NB: u16 = 3;
const IMAGE_REL_AMD64_REL32: u16 = 4;
const IMAGE_REL_AMD64_REL32_5: u16 = 9;
const IMAGE_REL_AMD64_SECREL: u16 = 11;

// Symbol storage classes
const IMAGE_SYM_CLASS_EXTERNAL: u8 = 2;
const IMAGE_SYM_CLASS_STATIC: u8 = 3;

#[derive(Clone)]
struct CoffReloc {
    offset: u32,
    sym_index: u32,
    rel_type: u16,
}

#[derive(Clone)]
struct CoffSection {
    name: String,
    characteristics: u32,
    raw_data: Vec<u8>,
    virtual_size: u32,
    relocs: Vec<CoffReloc>,
}

#[derive(Clone)]
struct CoffSymbol {
    name: String,
    value: u32,
    section_number: i16, // 1-based; 0=UNDEF, -1=ABS, -2=DEBUG
    storage_class: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SecGroup {
    Text,
    Rdata,
    Data,
    Bss,
    Ignore,
}

fn align_up(val: usize, align: usize) -> usize {
    if align == 0 {
        val
    } else {
        (val + align - 1) & !(align - 1)
    }
}

fn align_up_u32(val: u32, align: u32) -> u32 {
    if align == 0 {
        val
    } else {
        (val + align - 1) & !(align - 1)
    }
}

fn read_u16(b: &[u8], off: usize) -> Result<u16, String> {
    let s = b
        .get(off..off + 2)
        .ok_or_else(|| format!("COFF truncated reading u16 at 0x{off:x}"))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn read_i16(b: &[u8], off: usize) -> Result<i16, String> {
    Ok(read_u16(b, off)? as i16)
}

fn read_u32(b: &[u8], off: usize) -> Result<u32, String> {
    let s = b
        .get(off..off + 4)
        .ok_or_else(|| format!("COFF truncated reading u32 at 0x{off:x}"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_cstr(strtab: &[u8], off: usize) -> String {
    if off >= strtab.len() {
        return String::new();
    }
    let slice = &strtab[off..];
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).into_owned()
}

fn decode_coff_name(raw: &[u8], strtab: &[u8]) -> String {
    if raw[0] == b'/' {
        let end = raw[1..].iter().position(|&c| c == 0).unwrap_or(raw.len() - 1);
        if let Ok(s) = std::str::from_utf8(&raw[1..1 + end]) {
            if let Ok(off) = s.parse::<usize>() {
                return read_cstr(strtab, off);
            }
        }
    }
    let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).into_owned()
}

fn classify_section(sec: &CoffSection) -> SecGroup {
    let c = sec.characteristics;
    if (c & IMAGE_SCN_LNK_INFO) != 0 {
        return SecGroup::Ignore;
    }
    if sec.name.starts_with(".debug") || sec.name == ".drectve" || sec.name == ".pdata" {
        return SecGroup::Ignore;
    }
    if (c & IMAGE_SCN_MEM_DISCARDABLE) != 0 {
        return SecGroup::Ignore;
    }
    if (c & IMAGE_SCN_CNT_CODE) != 0 || (c & IMAGE_SCN_MEM_EXECUTE) != 0 {
        SecGroup::Text
    } else if (c & IMAGE_SCN_CNT_UNINITIALIZED_DATA) != 0 {
        SecGroup::Bss
    } else if (c & IMAGE_SCN_CNT_INITIALIZED_DATA) != 0 {
        if (c & IMAGE_SCN_MEM_WRITE) != 0 {
            SecGroup::Data
        } else {
            SecGroup::Rdata
        }
    } else {
        SecGroup::Ignore
    }
}

fn parse_coff(bytes: &[u8]) -> Result<(Vec<CoffSection>, Vec<Option<CoffSymbol>>), String> {
    if bytes.len() < 20 {
        return Err("COFF object too small".to_string());
    }
    let machine = read_u16(bytes, 0)?;
    if machine != IMAGE_FILE_MACHINE_AMD64 {
        return Err(format!(
            "Unsupported COFF machine 0x{machine:04x} (expected AMD64 0x8664)"
        ));
    }
    let num_sections = read_u16(bytes, 2)? as usize;
    let ptr_symtab = read_u32(bytes, 8)? as usize;
    let num_syms = read_u32(bytes, 12)? as usize;
    let opt_hdr_size = read_u16(bytes, 16)? as usize;

    let strtab_off = ptr_symtab
        .checked_add(num_syms.saturating_mul(18))
        .ok_or("COFF string table offset overflow")?;
    let strtab = if ptr_symtab != 0 && strtab_off < bytes.len() {
        &bytes[strtab_off..]
    } else {
        &[]
    };

    let sec_table_off = 20 + opt_hdr_size;
    let mut sections = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let off = sec_table_off + i * 40;
        let name_bytes = bytes
            .get(off..off + 8)
            .ok_or_else(|| format!("COFF section header {i} truncated"))?;
        let name = decode_coff_name(name_bytes, strtab);
        let virtual_size = read_u32(bytes, off + 8)?;
        let size_raw = read_u32(bytes, off + 16)?;
        let ptr_raw = read_u32(bytes, off + 20)? as usize;
        let ptr_reloc = read_u32(bytes, off + 24)? as usize;
        let num_reloc_u16 = read_u16(bytes, off + 32)?;
        let characteristics = read_u32(bytes, off + 36)?;

        let raw_data = if ptr_raw != 0 && size_raw > 0 {
            let end = ptr_raw + size_raw as usize;
            bytes
                .get(ptr_raw..end)
                .ok_or_else(|| format!("COFF section '{name}' raw data truncated"))?
                .to_vec()
        } else {
            Vec::new()
        };

        let mut relocs = Vec::new();
        if ptr_reloc != 0 && num_reloc_u16 > 0 {
            let (count, start_idx) = if (characteristics & IMAGE_SCN_LNK_NRELOC_OVFL) != 0
                && num_reloc_u16 == 0xFFFF
            {
                let real_count = read_u32(bytes, ptr_reloc)? as usize;
                (real_count, 1usize)
            } else {
                (num_reloc_u16 as usize, 0usize)
            };
            relocs.reserve(count.saturating_sub(start_idx));
            for r in start_idx..count {
                let roff = ptr_reloc + r * 10;
                relocs.push(CoffReloc {
                    offset: read_u32(bytes, roff)?,
                    sym_index: read_u32(bytes, roff + 4)?,
                    rel_type: read_u16(bytes, roff + 8)?,
                });
            }
        }

        sections.push(CoffSection {
            name,
            characteristics,
            raw_data,
            virtual_size,
            relocs,
        });
    }

    let mut symbols: Vec<Option<CoffSymbol>> = vec![None; num_syms];
    let mut s_idx = 0usize;
    while s_idx < num_syms {
        let off = ptr_symtab + s_idx * 18;
        let raw_name = bytes
            .get(off..off + 8)
            .ok_or_else(|| format!("COFF symbol {s_idx} truncated"))?;
        let name = if raw_name[0..4] == [0, 0, 0, 0] {
            let str_off = u32::from_le_bytes([raw_name[4], raw_name[5], raw_name[6], raw_name[7]])
                as usize;
            read_cstr(strtab, str_off)
        } else {
            let end = raw_name.iter().position(|&c| c == 0).unwrap_or(8);
            String::from_utf8_lossy(&raw_name[..end]).into_owned()
        };
        let value = read_u32(bytes, off + 8)?;
        let section_number = read_i16(bytes, off + 12)?;
        let storage_class = bytes[off + 16];
        let num_aux = bytes[off + 17] as usize;
        symbols[s_idx] = Some(CoffSymbol {
            name,
            value,
            section_number,
            storage_class,
        });
        s_idx += 1 + num_aux;
    }

    Ok((sections, symbols))
}

fn ucrt_import_symbol(name: &str) -> bool {
    matches!(
        name,
        "memcpy"
            | "memmove"
            | "memset"
            | "memcmp"
            | "floor"
            | "ceil"
            | "trunc"
            | "round"
            | "nearbyint"
            | "rint"
            | "fma"
            | "fmod"
            | "pow"
            | "sin"
            | "cos"
            | "tan"
            | "asin"
            | "acos"
            | "atan"
            | "atan2"
            | "sinh"
            | "cosh"
            | "tanh"
            | "sqrt"
            | "cbrt"
            | "exp"
            | "exp2"
            | "log"
            | "log2"
            | "log10"
            | "hypot"
            | "floorf"
            | "ceilf"
            | "truncf"
            | "roundf"
            | "fmaf"
            | "fmodf"
            | "powf"
            | "sqrtf"
            | "strlen"
            | "strcmp"
            | "strncmp"
            | "malloc"
            | "free"
            | "realloc"
            | "calloc"
            | "exit"
            | "abort"
    )
}

fn classify_import_dll<'a>(sym_name: &str, rt_dll_name: &'a str) -> Option<&'a str> {
    if sym_name == "ExitProcess" {
        Some("kernel32.dll")
    } else if sym_name.starts_with("zeng_rt_") {
        Some(rt_dll_name)
    } else if ucrt_import_symbol(sym_name) {
        Some("ucrtbase.dll")
    } else {
        None
    }
}

/// CRT-free Win64 `_start` entry stub (18 bytes, padded to 32):
///   0..4  : sub rsp, 0x28          (48 83 EC 28)
///   4..9  : call main              (E8 rel32)
///   9..11 : mov ecx, eax           (89 C1)
///  11..17 : call [rip+ExitProcess] (FF 15 rel32)
///  17     : int3                   (CC)
const START_STUB_SIZE: usize = 32;
const START_CALL_MAIN_DISP_OFF: usize = 5;
const START_CALL_EXIT_DISP_OFF: usize = 13;

fn build_start_stub() -> [u8; START_STUB_SIZE] {
    let mut s = [0x90u8; START_STUB_SIZE]; // NOP pad
    s[0..4].copy_from_slice(&[0x48, 0x83, 0xEC, 0x28]);
    s[4..9].copy_from_slice(&[0xE8, 0x00, 0x00, 0x00, 0x00]);
    s[9..11].copy_from_slice(&[0x89, 0xC1]);
    s[11..17].copy_from_slice(&[0xFF, 0x15, 0x00, 0x00, 0x00, 0x00]);
    s[17] = 0xCC;
    s
}

/// Register-preserving Win64 `__chkstk` / `___chkstk_ms` stack probe stub (padded to 80 bytes).
fn build_chkstk_stub() -> [u8; 80] {
    let code: &[u8] = &[
        0x48, 0x83, 0xEC, 0x10,                         // sub rsp, 0x10
        0x4C, 0x89, 0x14, 0x24,                         // mov [rsp], r10
        0x4C, 0x89, 0x5C, 0x24, 0x08,                   // mov [rsp+8], r11
        0x4D, 0x33, 0xDB,                               // xor r11, r11
        0x4C, 0x8D, 0x54, 0x24, 0x18,                   // lea r10, [rsp+0x18]
        0x4C, 0x2B, 0xD0,                               // sub r10, rax
        0x4D, 0x0F, 0x42, 0xD3,                         // cmovb r10, r11
        0x65, 0x4C, 0x8B, 0x1C, 0x25, 0x10, 0x00, 0x00, 0x00, // mov r11, gs:[0x10]
        0x4D, 0x3B, 0xD3,                               // cmp r10, r11
        0x73, 0x16,                                     // jae +22 (.done)
        0x66, 0x41, 0x81, 0xE2, 0x00, 0xF0,             // and r10w, 0xF000
        // .loop:
        0x4D, 0x8D, 0x9B, 0x00, 0xF0, 0xFF, 0xFF,       // lea r11, [r11-0x1000]
        0x41, 0xF6, 0x03, 0x00,                         // test byte ptr [r11], 0
        0x4D, 0x3B, 0xD3,                               // cmp r10, r11
        0x75, 0xF0,                                     // jne -16 (.loop)
        // .done:
        0x4C, 0x8B, 0x14, 0x24,                         // mov r10, [rsp]
        0x4C, 0x8B, 0x5C, 0x24, 0x08,                   // mov r11, [rsp+8]
        0x48, 0x83, 0xC4, 0x10,                         // add rsp, 0x10
        0xC3,                                           // ret
    ];
    let mut s = [0x90u8; 80];
    s[..code.len()].copy_from_slice(code);
    s
}

struct PlacedSection {
    group: SecGroup,
    offset_in_group: usize,
}

/// Link a Windows x64 COFF object (`.obj`) emitted by Cranelift directly into
/// a runnable PE32+ console executable (`.exe`).
pub fn link_coff_to_pe64(
    obj_bytes: &[u8],
    out_exe: &Path,
    rt_dll_name: &str,
) -> Result<(), String> {
    let (sections, symbols) = parse_coff(obj_bytes)?;

    // 1. Assemble .text, .rdata, .data (+ .bss tail) buffers with 16-byte internal alignment.
    let mut text_buf = Vec::new();
    text_buf.extend_from_slice(&build_start_stub());
    let chkstk_text_off = text_buf.len();
    text_buf.extend_from_slice(&build_chkstk_stub());

    let mut rdata_buf = Vec::new();
    let mut data_buf = Vec::new();
    let mut bss_size: usize = 0;

    let mut placed: Vec<PlacedSection> = Vec::with_capacity(sections.len());
    for sec in &sections {
        let group = classify_section(sec);
        match group {
            SecGroup::Text => {
                let off = align_up(text_buf.len(), INTERNAL_ALIGN);
                text_buf.resize(off, 0x90);
                text_buf.extend_from_slice(&sec.raw_data);
                if sec.virtual_size as usize > sec.raw_data.len() {
                    text_buf.resize(off + sec.virtual_size as usize, 0x90);
                }
                placed.push(PlacedSection { group, offset_in_group: off });
            }
            SecGroup::Rdata => {
                let off = align_up(rdata_buf.len(), INTERNAL_ALIGN);
                rdata_buf.resize(off, 0);
                rdata_buf.extend_from_slice(&sec.raw_data);
                if sec.virtual_size as usize > sec.raw_data.len() {
                    rdata_buf.resize(off + sec.virtual_size as usize, 0);
                }
                placed.push(PlacedSection { group, offset_in_group: off });
            }
            SecGroup::Data => {
                let off = align_up(data_buf.len(), INTERNAL_ALIGN);
                data_buf.resize(off, 0);
                data_buf.extend_from_slice(&sec.raw_data);
                if sec.virtual_size as usize > sec.raw_data.len() {
                    data_buf.resize(off + sec.virtual_size as usize, 0);
                }
                placed.push(PlacedSection { group, offset_in_group: off });
            }
            SecGroup::Bss => {
                // Keep BSS after initialized data; offset will be adjusted once data_buf is finalized.
                let off = align_up(bss_size, INTERNAL_ALIGN);
                let sz = (sec.virtual_size as usize).max(sec.raw_data.len());
                bss_size = off + sz;
                placed.push(PlacedSection { group, offset_in_group: off });
            }
            SecGroup::Ignore => {
                placed.push(PlacedSection { group, offset_in_group: 0 });
            }
        }
    }

    let bss_base_in_data = align_up(data_buf.len(), INTERNAL_ALIGN);
    let data_virtual_size = if bss_size > 0 {
        bss_base_in_data + bss_size
    } else {
        data_buf.len()
    };

    // 2. Collect all external imported symbols referenced by relocations in active sections.
    let mut dll_imports: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut ensure_import = |sym_name: &str| -> Result<(), String> {
        let dll = classify_import_dll(sym_name, rt_dll_name).ok_or_else(|| {
            format!(
                "Native PE64 linker: unresolved external symbol '{sym_name}' \
                 (try --linker msvc if this requires a static MSVC library)"
            )
        })?;
        let list = dll_imports.entry(dll.to_string()).or_default();
        if !list.iter().any(|s| s == sym_name) {
            list.push(sym_name.to_string());
        }
        Ok(())
    };
    ensure_import("ExitProcess")?;

    let mut local_globals: HashMap<String, (usize, u32)> = HashMap::new(); // name -> (sec_idx_0, value)
    for sym in symbols.iter().flatten() {
        if sym.section_number > 0
            && (sym.storage_class == IMAGE_SYM_CLASS_EXTERNAL
                || sym.storage_class == IMAGE_SYM_CLASS_STATIC)
        {
            let si = (sym.section_number - 1) as usize;
            if si < placed.len() && placed[si].group != SecGroup::Ignore {
                // External symbols always win over static if same name.
                if sym.storage_class == IMAGE_SYM_CLASS_EXTERNAL
                    || !local_globals.contains_key(&sym.name)
                {
                    local_globals.insert(sym.name.clone(), (si, sym.value));
                }
            }
        }
    }

    for (si, sec) in sections.iter().enumerate() {
        if placed[si].group == SecGroup::Ignore {
            continue;
        }
        for rel in &sec.relocs {
            let sym = symbols
                .get(rel.sym_index as usize)
                .and_then(|o| o.as_ref())
                .ok_or_else(|| format!("Invalid symbol index {} in '{}'", rel.sym_index, sec.name))?;
            if sym.section_number == 0 {
                if sym.name == "__chkstk" || sym.name == "___chkstk_ms" {
                    continue;
                }
                if local_globals.contains_key(&sym.name) {
                    continue;
                }
                ensure_import(&sym.name)?;
            }
        }
    }

    // Sort function names per DLL deterministically.
    for list in dll_imports.values_mut() {
        list.sort();
    }

    // 3. Reserve 6-byte import thunks at the end of .text.
    let thunk_base_off = align_up(text_buf.len(), INTERNAL_ALIGN);
    let mut thunk_offsets: HashMap<String, usize> = HashMap::new();
    let mut cur_thunk = thunk_base_off;
    for list in dll_imports.values() {
        for sym_name in list {
            thunk_offsets.insert(sym_name.clone(), cur_thunk);
            cur_thunk += 6;
        }
    }
    text_buf.resize(cur_thunk, 0xCC);

    // 4. Layout PE sections (virtual addresses).
    // Header size: DOS(64) + PE sig(4) + FileHdr(20) + OptHdr64(240) + 5*SecHdr(200) = 528 -> 0x400.
    let num_pe_sections: u16 = 5;
    let headers_size = align_up_u32(64 + 4 + 20 + 240 + num_pe_sections as u32 * 40, FILE_ALIGNMENT);

    let text_rva = SECTION_ALIGNMENT;
    let rdata_rva = text_rva + align_up_u32(text_buf.len().max(1) as u32, SECTION_ALIGNMENT);
    let data_rva = rdata_rva + align_up_u32(rdata_buf.len().max(1) as u32, SECTION_ALIGNMENT);
    let idata_rva = data_rva + align_up_u32(data_virtual_size.max(1) as u32, SECTION_ALIGNMENT);

    // Build .idata buffer now that idata_rva is known.
    let (idata_buf, iat_rvas, iat_total_rva, iat_total_size) =
        build_idata(idata_rva, &dll_imports);
    let reloc_rva = idata_rva + align_up_u32(idata_buf.len().max(1) as u32, SECTION_ALIGNMENT);

    // Patch 6-byte import thunks: FF 25 <rel32 to IAT slot>
    for (sym_name, &t_off) in &thunk_offsets {
        let iat_rva = *iat_rvas
            .get(sym_name)
            .ok_or_else(|| format!("Internal error: missing IAT slot for {sym_name}"))?;
        let next_ip = text_rva + (t_off as u32) + 6;
        let disp = (iat_rva as i64 - next_ip as i64) as i32;
        text_buf[t_off] = 0xFF;
        text_buf[t_off + 1] = 0x25;
        text_buf[t_off + 2..t_off + 6].copy_from_slice(&disp.to_le_bytes());
    }

    // Helper: compute RVA for a section + offset.
    let section_rva = |sec_idx: usize, offset: u32| -> Result<u32, String> {
        let p = placed
            .get(sec_idx)
            .ok_or_else(|| format!("Invalid section index {sec_idx}"))?;
        let base = match p.group {
            SecGroup::Text => text_rva + p.offset_in_group as u32,
            SecGroup::Rdata => rdata_rva + p.offset_in_group as u32,
            SecGroup::Data => data_rva + p.offset_in_group as u32,
            SecGroup::Bss => data_rva + (bss_base_in_data + p.offset_in_group) as u32,
            SecGroup::Ignore => {
                return Err(format!(
                    "Relocation targets ignored COFF section '{}'",
                    sections[sec_idx].name
                ));
            }
        };
        Ok(base + offset)
    };

    // Resolve `main` entry point.
    let (main_si, main_val) = local_globals
        .get("main")
        .copied()
        .ok_or_else(|| "COFF object is missing exported 'main' symbol".to_string())?;
    let main_rva = section_rva(main_si, main_val)?;

    // Patch `_start` stub calls to `main` and `ExitProcess`.
    {
        let main_next = text_rva + (START_CALL_MAIN_DISP_OFF as u32) + 4;
        let main_disp = (main_rva as i64 - main_next as i64) as i32;
        text_buf[START_CALL_MAIN_DISP_OFF..START_CALL_MAIN_DISP_OFF + 4]
            .copy_from_slice(&main_disp.to_le_bytes());

        let exit_iat = *iat_rvas
            .get("ExitProcess")
            .ok_or("Internal error: missing ExitProcess IAT")?;
        let exit_next = text_rva + (START_CALL_EXIT_DISP_OFF as u32) + 4;
        let exit_disp = (exit_iat as i64 - exit_next as i64) as i32;
        text_buf[START_CALL_EXIT_DISP_OFF..START_CALL_EXIT_DISP_OFF + 4]
            .copy_from_slice(&exit_disp.to_le_bytes());
    }

    // 5. Apply all COFF relocations & collect ADDR64 RVAs for .reloc (ASLR).
    let mut dir64_relocs: Vec<u32> = Vec::new();
    for (si, sec) in sections.iter().enumerate() {
        let p = &placed[si];
        if p.group == SecGroup::Ignore {
            continue;
        }
        let (target_buf, group_base_rva): (&mut Vec<u8>, u32) = match p.group {
            SecGroup::Text => (&mut text_buf, text_rva),
            SecGroup::Rdata => (&mut rdata_buf, rdata_rva),
            SecGroup::Data => (&mut data_buf, data_rva),
            _ => continue,
        };
        let sec_base_off = p.offset_in_group;
        let sec_base_rva = group_base_rva + sec_base_off as u32;

        for rel in &sec.relocs {
            if rel.rel_type == IMAGE_REL_AMD64_ABSOLUTE {
                continue;
            }
            let sym = symbols
                .get(rel.sym_index as usize)
                .and_then(|o| o.as_ref())
                .ok_or_else(|| format!("Invalid symbol index {}", rel.sym_index))?;

            let (target_rva, target_sec_off) = if sym.section_number > 0 {
                let tsi = (sym.section_number - 1) as usize;
                (section_rva(tsi, sym.value)?, sym.value)
            } else if sym.section_number == 0 {
                if sym.name == "__chkstk" || sym.name == "___chkstk_ms" {
                    (text_rva + chkstk_text_off as u32, chkstk_text_off as u32)
                } else if let Some(&(tsi, val)) = local_globals.get(&sym.name) {
                    (section_rva(tsi, val)?, val)
                } else {
                    let t_off = *thunk_offsets.get(&sym.name).ok_or_else(|| {
                        format!("Missing import thunk for '{}'", sym.name)
                    })?;
                    (text_rva + t_off as u32, t_off as u32)
                }
            } else {
                // Absolute symbol
                (sym.value, sym.value)
            };

            let site_off = sec_base_off + rel.offset as usize;
            let site_rva = sec_base_rva + rel.offset;

            match rel.rel_type {
                IMAGE_REL_AMD64_ADDR64 => {
                    let cur = u64::from_le_bytes(
                        target_buf[site_off..site_off + 8].try_into().unwrap(),
                    );
                    let val = cur.wrapping_add(IMAGE_BASE + target_rva as u64);
                    target_buf[site_off..site_off + 8].copy_from_slice(&val.to_le_bytes());
                    dir64_relocs.push(site_rva);
                }
                IMAGE_REL_AMD64_ADDR32 => {
                    let cur = u32::from_le_bytes(
                        target_buf[site_off..site_off + 4].try_into().unwrap(),
                    );
                    let val = cur.wrapping_add((IMAGE_BASE + target_rva as u64) as u32);
                    target_buf[site_off..site_off + 4].copy_from_slice(&val.to_le_bytes());
                }
                IMAGE_REL_AMD64_ADDR32NB => {
                    let cur = u32::from_le_bytes(
                        target_buf[site_off..site_off + 4].try_into().unwrap(),
                    );
                    let val = cur.wrapping_add(target_rva);
                    target_buf[site_off..site_off + 4].copy_from_slice(&val.to_le_bytes());
                }
                t if t >= IMAGE_REL_AMD64_REL32 && t <= IMAGE_REL_AMD64_REL32_5 => {
                    let extra = (t - IMAGE_REL_AMD64_REL32) as i64;
                    let cur = i32::from_le_bytes(
                        target_buf[site_off..site_off + 4].try_into().unwrap(),
                    ) as i64;
                    let disp = cur + target_rva as i64 - (site_rva as i64 + 4 + extra);
                    if disp < i32::MIN as i64 || disp > i32::MAX as i64 {
                        return Err(format!(
                            "REL32 overflow relocating '{}' in '{}'",
                            sym.name, sec.name
                        ));
                    }
                    target_buf[site_off..site_off + 4].copy_from_slice(&(disp as i32).to_le_bytes());
                }
                IMAGE_REL_AMD64_SECREL => {
                    let cur = u32::from_le_bytes(
                        target_buf[site_off..site_off + 4].try_into().unwrap(),
                    );
                    let val = cur.wrapping_add(target_sec_off);
                    target_buf[site_off..site_off + 4].copy_from_slice(&val.to_le_bytes());
                }
                other => {
                    return Err(format!(
                        "Unsupported COFF x64 relocation type {other} for '{}' in '{}'",
                        sym.name, sec.name
                    ));
                }
            }
        }
    }

    // 6. Build .reloc section.
    let reloc_buf = build_reloc_section(&mut dir64_relocs);

    // 7. Compute file offsets & assemble full PE32+ binary.
    let text_raw_sz = align_up_u32(text_buf.len().max(1) as u32, FILE_ALIGNMENT);
    let rdata_raw_sz = align_up_u32(rdata_buf.len().max(1) as u32, FILE_ALIGNMENT);
    let data_raw_sz = align_up_u32(data_buf.len().max(1) as u32, FILE_ALIGNMENT);
    let idata_raw_sz = align_up_u32(idata_buf.len().max(1) as u32, FILE_ALIGNMENT);
    let reloc_raw_sz = align_up_u32(reloc_buf.len().max(1) as u32, FILE_ALIGNMENT);

    let text_raw_ptr = headers_size;
    let rdata_raw_ptr = text_raw_ptr + text_raw_sz;
    let data_raw_ptr = rdata_raw_ptr + rdata_raw_sz;
    let idata_raw_ptr = data_raw_ptr + data_raw_sz;
    let reloc_raw_ptr = idata_raw_ptr + idata_raw_sz;

    let size_of_image = reloc_rva + align_up_u32(reloc_buf.len().max(1) as u32, SECTION_ALIGNMENT);
    let total_file_size = (reloc_raw_ptr + reloc_raw_sz) as usize;
    let mut out = vec![0u8; total_file_size];

    // DOS header
    out[0..2].copy_from_slice(b"MZ");
    out[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());

    // PE signature
    let pe = 0x40usize;
    out[pe..pe + 4].copy_from_slice(b"PE\0\0");

    // COFF File Header (20 bytes)
    let fh = pe + 4;
    out[fh..fh + 2].copy_from_slice(&IMAGE_FILE_MACHINE_AMD64.to_le_bytes());
    out[fh + 2..fh + 4].copy_from_slice(&num_pe_sections.to_le_bytes());
    out[fh + 16..fh + 18].copy_from_slice(&240u16.to_le_bytes()); // SizeOfOptionalHeader
    out[fh + 18..fh + 20].copy_from_slice(&0x0022u16.to_le_bytes()); // EXECUTABLE_IMAGE | LARGE_ADDRESS_AWARE

    // Optional Header PE32+ (240 bytes)
    let oh = fh + 20;
    out[oh..oh + 2].copy_from_slice(&0x020Bu16.to_le_bytes()); // PE32+
    out[oh + 2] = 14; // MajorLinkerVersion
    out[oh + 4..oh + 8].copy_from_slice(&text_raw_sz.to_le_bytes()); // SizeOfCode
    let init_data_sz = rdata_raw_sz + data_raw_sz + idata_raw_sz + reloc_raw_sz;
    out[oh + 8..oh + 12].copy_from_slice(&init_data_sz.to_le_bytes());
    out[oh + 16..oh + 20].copy_from_slice(&text_rva.to_le_bytes()); // AddressOfEntryPoint (_start)
    out[oh + 20..oh + 24].copy_from_slice(&text_rva.to_le_bytes()); // BaseOfCode
    out[oh + 24..oh + 32].copy_from_slice(&IMAGE_BASE.to_le_bytes());
    out[oh + 32..oh + 36].copy_from_slice(&SECTION_ALIGNMENT.to_le_bytes());
    out[oh + 36..oh + 40].copy_from_slice(&FILE_ALIGNMENT.to_le_bytes());
    out[oh + 40..oh + 42].copy_from_slice(&6u16.to_le_bytes()); // MajorOSVersion
    out[oh + 48..oh + 50].copy_from_slice(&6u16.to_le_bytes()); // MajorSubsystemVersion
    out[oh + 56..oh + 60].copy_from_slice(&size_of_image.to_le_bytes());
    out[oh + 60..oh + 64].copy_from_slice(&headers_size.to_le_bytes());
    out[oh + 68..oh + 70].copy_from_slice(&3u16.to_le_bytes()); // IMAGE_SUBSYSTEM_WINDOWS_CUI (console)
    // DllCharacteristics: HIGH_ENTROPY_VA | DYNAMIC_BASE | NX_COMPAT | TERMINAL_SERVER_AWARE
    out[oh + 70..oh + 72].copy_from_slice(&0x8160u16.to_le_bytes());
    // 32 MB stack reserve (matches src/main.rs), 64 KB commit
    out[oh + 72..oh + 80].copy_from_slice(&0x0200_0000u64.to_le_bytes());
    out[oh + 80..oh + 88].copy_from_slice(&0x0001_0000u64.to_le_bytes());
    out[oh + 88..oh + 96].copy_from_slice(&0x0010_0000u64.to_le_bytes()); // heap reserve 1 MB
    out[oh + 96..oh + 104].copy_from_slice(&0x0000_1000u64.to_le_bytes()); // heap commit 4 KB
    out[oh + 108..oh + 112].copy_from_slice(&16u32.to_le_bytes()); // NumberOfRvaAndSizes

    // Data Directories (starting at oh + 112)
    let dd = oh + 112;
    // [1] Import Table
    let import_dir_sz = (dll_imports.len() as u32 + 1) * 20;
    out[dd + 8..dd + 12].copy_from_slice(&idata_rva.to_le_bytes());
    out[dd + 12..dd + 16].copy_from_slice(&import_dir_sz.to_le_bytes());
    // [5] Base Relocation Table
    if !reloc_buf.is_empty() {
        out[dd + 40..dd + 44].copy_from_slice(&reloc_rva.to_le_bytes());
        out[dd + 44..dd + 48].copy_from_slice(&(reloc_buf.len() as u32).to_le_bytes());
    }
    // [12] IAT
    out[dd + 96..dd + 100].copy_from_slice(&iat_total_rva.to_le_bytes());
    out[dd + 100..dd + 104].copy_from_slice(&iat_total_size.to_le_bytes());

    // Section Table
    let st = oh + 240;
    let write_sec_hdr = |buf: &mut [u8],
                         idx: usize,
                         name: &[u8; 8],
                         vsize: u32,
                         vrva: u32,
                         rsize: u32,
                         rptr: u32,
                         chars: u32| {
        let o = st + idx * 40;
        buf[o..o + 8].copy_from_slice(name);
        buf[o + 8..o + 12].copy_from_slice(&vsize.to_le_bytes());
        buf[o + 12..o + 16].copy_from_slice(&vrva.to_le_bytes());
        buf[o + 16..o + 20].copy_from_slice(&rsize.to_le_bytes());
        buf[o + 20..o + 24].copy_from_slice(&rptr.to_le_bytes());
        buf[o + 36..o + 40].copy_from_slice(&chars.to_le_bytes());
    };
    write_sec_hdr(
        &mut out,
        0,
        b".text\0\0\0",
        text_buf.len().max(1) as u32,
        text_rva,
        text_raw_sz,
        text_raw_ptr,
        IMAGE_SCN_CNT_CODE | IMAGE_SCN_MEM_EXECUTE | IMAGE_SCN_MEM_READ,
    );
    write_sec_hdr(
        &mut out,
        1,
        b".rdata\0\0",
        rdata_buf.len().max(1) as u32,
        rdata_rva,
        rdata_raw_sz,
        rdata_raw_ptr,
        IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ,
    );
    write_sec_hdr(
        &mut out,
        2,
        b".data\0\0\0",
        data_virtual_size.max(1) as u32,
        data_rva,
        data_raw_sz,
        data_raw_ptr,
        IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ | IMAGE_SCN_MEM_WRITE,
    );
    write_sec_hdr(
        &mut out,
        3,
        b".idata\0\0",
        idata_buf.len().max(1) as u32,
        idata_rva,
        idata_raw_sz,
        idata_raw_ptr,
        IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ | IMAGE_SCN_MEM_WRITE,
    );
    write_sec_hdr(
        &mut out,
        4,
        b".reloc\0\0",
        reloc_buf.len().max(1) as u32,
        reloc_rva,
        reloc_raw_sz,
        reloc_raw_ptr,
        IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_DISCARDABLE | IMAGE_SCN_MEM_READ,
    );

    // Copy section payloads
    out[text_raw_ptr as usize..text_raw_ptr as usize + text_buf.len()].copy_from_slice(&text_buf);
    out[rdata_raw_ptr as usize..rdata_raw_ptr as usize + rdata_buf.len()]
        .copy_from_slice(&rdata_buf);
    out[data_raw_ptr as usize..data_raw_ptr as usize + data_buf.len()].copy_from_slice(&data_buf);
    out[idata_raw_ptr as usize..idata_raw_ptr as usize + idata_buf.len()]
        .copy_from_slice(&idata_buf);
    out[reloc_raw_ptr as usize..reloc_raw_ptr as usize + reloc_buf.len()]
        .copy_from_slice(&reloc_buf);

    if let Some(parent) = out_exe.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    fs::write(out_exe, &out)
        .map_err(|e| format!("Failed to write PE64 executable '{}': {e}", out_exe.display()))?;
    Ok(())
}

fn build_idata(
    idata_rva: u32,
    dll_imports: &BTreeMap<String, Vec<String>>,
) -> (Vec<u8>, HashMap<String, u32>, u32, u32) {
    let num_dlls = dll_imports.len();
    let desc_size = (num_dlls + 1) * 20;
    let total_entries: usize = dll_imports.values().map(|v| v.len() + 1).sum();
    let ilt_start = align_up(desc_size, 8);
    let ilt_size = total_entries * 8;
    let iat_start = ilt_start + ilt_size;
    let iat_size = total_entries * 8;
    let mut buf = vec![0u8; iat_start + iat_size];
    let mut iat_rvas: HashMap<String, u32> = HashMap::new();

    let mut cur_entry_idx = 0usize;
    for (dll_idx, (dll_name, funcs)) in dll_imports.iter().enumerate() {
        let ilt_off = ilt_start + cur_entry_idx * 8;
        let iat_off = iat_start + cur_entry_idx * 8;
        let dll_name_rva = idata_rva + buf.len() as u32;
        buf.extend_from_slice(dll_name.as_bytes());
        buf.push(0);
        if buf.len() % 2 != 0 {
            buf.push(0);
        }

        let desc_off = dll_idx * 20;
        buf[desc_off..desc_off + 4].copy_from_slice(&(idata_rva + ilt_off as u32).to_le_bytes());
        buf[desc_off + 12..desc_off + 16].copy_from_slice(&dll_name_rva.to_le_bytes());
        buf[desc_off + 16..desc_off + 20]
            .copy_from_slice(&(idata_rva + iat_off as u32).to_le_bytes());

        for (fi, func_name) in funcs.iter().enumerate() {
            let hn_rva = idata_rva + buf.len() as u32;
            buf.extend_from_slice(&[0, 0]); // hint = 0
            buf.extend_from_slice(func_name.as_bytes());
            buf.push(0);
            if buf.len() % 2 != 0 {
                buf.push(0);
            }
            let e_bytes = (hn_rva as u64).to_le_bytes();
            let ilt_e = ilt_off + fi * 8;
            let iat_e = iat_off + fi * 8;
            buf[ilt_e..ilt_e + 8].copy_from_slice(&e_bytes);
            buf[iat_e..iat_e + 8].copy_from_slice(&e_bytes);
            iat_rvas.insert(func_name.clone(), idata_rva + iat_e as u32);
        }
        cur_entry_idx += funcs.len() + 1;
    }

    (buf, iat_rvas, idata_rva + iat_start as u32, iat_size as u32)
}

fn build_reloc_section(dir64_relocs: &mut [u32]) -> Vec<u8> {
    if dir64_relocs.is_empty() {
        return Vec::new();
    }
    dir64_relocs.sort_unstable();
    let mut blocks: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
    for &rva in dir64_relocs.iter() {
        let page = rva & !0xFFF;
        let off = (rva & 0xFFF) as u16;
        blocks.entry(page).or_default().push(0xA000 | off); // IMAGE_REL_BASED_DIR64
    }
    let mut buf = Vec::new();
    for (page, mut entries) in blocks {
        if entries.len() % 2 != 0 {
            entries.push(0); // pad to 4-byte boundary
        }
        let block_size = (8 + entries.len() * 2) as u32;
        buf.extend_from_slice(&page.to_le_bytes());
        buf.extend_from_slice(&block_size.to_le_bytes());
        for e in entries {
            buf.extend_from_slice(&e.to_le_bytes());
        }
    }
    buf
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use crate::codegen::cranelift_obj::emit_object;
    use crate::parse_and_check;
    use std::process::Command;

    fn run_pe_linked_program(name: &str, src: &str) -> String {
        let rt_dll = Path::new("target/release/braiter_rt.dll");
        if !rt_dll.exists() {
            panic!("target/release/braiter_rt.dll must exist before running PE linker tests");
        }
        let prog = parse_and_check(src).expect("parse & check ok");
        let obj = emit_object(&prog).expect("emit COFF object ok");
        let tmp_dir = Path::new(r"C:\Windows\Temp").join(format!("zg_pe_test_{name}"));
        let _ = fs::create_dir_all(&tmp_dir);
        let exe = tmp_dir.join(format!("{name}.exe"));
        let dst_dll = tmp_dir.join("braiter_rt.dll");
        fs::copy(rt_dll, &dst_dll).expect("copy braiter_rt.dll");
        link_coff_to_pe64(&obj, &exe, "braiter_rt.dll").expect("PE64 link ok");

        let out = Command::new(&exe)
            .output()
            .unwrap_or_else(|e| panic!("failed to run {}: {e}", exe.display()));
        assert!(
            out.status.success(),
            "PE64 exe exited with {:?}\nstderr: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let _ = fs::remove_dir_all(&tmp_dir);
        stdout
    }

    #[test]
    fn pe_linker_runs_hello_loops_and_math() {
        let src = r#"<!DOCTYPE app.windows>
var sum: num = 0
for i in 1, 10, 1 {
    sum += i
}
print("SUM={sum} SQRT={math.sqrt(16)}")
"#;
        let out = run_pe_linked_program("hello_math", src);
        assert!(out.contains("SUM=55"), "unexpected output: {out:?}");
        assert!(out.contains("SQRT=4"), "unexpected output: {out:?}");
    }

    #[test]
    fn pe_linker_runs_arc_lists_structs_and_closures() {
        let src = r#"<!DOCTYPE app.windows>
type Point {
    x: num
    y: num
}
var p = Point(x: 3, y: 4)
list nums: num = [30, 10, 20]
nums.sort()
var scale = x => x * 2
var s: text = "臻Zheng"
print("P={p.x},{p.y} SORT={nums[0]},{nums[2]} CL={scale(7)} LEN={s.length()}")
"#;
        let out = run_pe_linked_program("structs_arc", src);
        assert!(out.contains("P=3,4"), "unexpected output: {out:?}");
        assert!(out.contains("SORT=10,30"), "unexpected output: {out:?}");
        assert!(out.contains("CL=14"), "unexpected output: {out:?}");
        assert!(out.contains("LEN=6"), "unexpected output: {out:?}");
    }
}
