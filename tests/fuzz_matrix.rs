use std::panic::{catch_unwind, AssertUnwindSafe};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        let i = (self.next() as usize) % items.len();
        items[i]
    }
}

fn run_frontend_pipeline(src: &str) {
    let tokens = match braiter::lexer::tokenize(src) {
        Ok(t) => t,
        Err(_) => return,
    };
    let prog = match braiter::parser::parse(&tokens) {
        Ok(p) => p,
        Err(_) => return,
    };
    let _ = braiter::tools::formatter::format_source(src);
    let _ = braiter::checker::check(&prog);
    let mono = braiter::mono::monomorphize(&prog);
    match mono.doc_type {
        braiter::token::DocType::Web => {
            let _ = braiter::codegen::web::emit_html_with_base(&mono, None);
        }
        braiter::token::DocType::AppLinux => {
            let _ = braiter::codegen::llvm_ir::emit_llvm_ir(
                &mono,
                braiter::codegen::TargetPlatform::from_doctype(mono.doc_type),
            );
        }
        braiter::token::DocType::AppWindows | braiter::token::DocType::Script => {
            let _ = braiter::codegen::llvm_ir::emit_llvm_ir(
                &mono,
                braiter::codegen::TargetPlatform::from_doctype(mono.doc_type),
            );
            // Only attempt object codegen if checker succeeded
            if braiter::checker::check(&prog).is_ok() {
                let _ = braiter::codegen::cranelift_obj::emit_object(&mono);
            }
        }
    }
}

#[test]
fn fuzz_2000_adversarial_and_mutated_inputs_never_panic() {
    let mut rng = Rng(0x2026_1226_CAFE_BABE);
    let doctypes = [
        "<!DOCTYPE app.windows>\n",
        "<!DOCTYPE app.linux>\n",
        "<!DOCTYPE web>\n",
        "<!DOCTYPE script>\n",
    ];
    let atoms = [
        "var ", "const ", "list ", "map ", "func ", "type ", "enum ", "extend ",
        "use ", "pub ", "as ", "weak ", "async ", "await ", "spawn ", "match ",
        "if ", "else ", "for ", "in ", "while ", "loop ", "try ", "catch ", "finally ",
        "throw ", "return ", "break ", "continue ", "window ", "stage ", "ext math\n",
        "ext window\n", "ext game\n", "get ", "post ", "before:\n", "after 1:\n",
        "num", "text", "bool", "any", "null", "true", "false", "分數", "座標",
        "x", "y", "f", "T", "0", "123", "3.14", "\"hi\"", "\"{x}\"", "'abc'",
        "(", ")", "{", "}", "[", "]", "<", ">", ":", ";", ",", ".", "?", "??",
        "=", "==", "!=", "->", "=>", "+", "-", "*", "/", "%", "**", "!", "\n", "\t",
        "    ", "# comment\n", "/* block", "*/", "\"unterminated", "'\0'", "😀", "臻",
    ];

    let mut cases: Vec<String> = Vec::with_capacity(2200);

    // 1. 1,200 random token-soup programs across all 4 doctypes
    for i in 0..1200 {
        let mut s = String::from(doctypes[i % doctypes.len()]);
        let n = 1 + (rng.next() as usize % 36);
        for _ in 0..n {
            s.push_str(rng.pick(&atoms));
        }
        cases.push(s);
    }

    // 2. 600 mutated valid seeds across all 4 doctypes
    let seeds = [
        "<!DOCTYPE app.windows>\nvar x: num = 1\nfunc add(a: num, b: num): num { return a + b }\nprint(\"{add(x, 2)}\")\n",
        "<!DOCTYPE app.windows>\nenum Opt<T> { Some(v: T)\nNone }\nvar o: Opt<num> = Opt.Some(5)\nmatch o { Opt.Some(v) -> print(\"{v}\")\nOpt.None -> print(\"n\") }\n",
        "<!DOCTYPE app.windows>\nasync func sq(n: num): num { return n * n }\nvar t = sq(3)\nprint(\"{await t}\")\n",
        "<!DOCTYPE app.windows>\next window\nvar c: num = 0\nwindow \"T\" (320 x 240):\n\tmenubar:\n\t\tmenu \"F\":\n\t\t\titem \"A\" -> { c += 1 }\n\theading \"Hi\"\n",
        "<!DOCTYPE app.windows>\next game\nstage \"G\" (320 x 240):\n\ton draw:\n\t\tdraw.clear(\"#000000\")\n\t\tdraw.text(10, 10, \"臻\", 1, \"#ffffff\")\n",
        "<!DOCTYPE web>\ntitle = \"Demo\"\nvar n: num = 0\nbody:\n\tbutton(onclick = { n += 1 }) \"+1\"\n\tp \"{n}\"\n",
        "<!DOCTYPE script>\nport = 8080\nget \"/ping\":\n\treturn { \"ok\": true }\n",
        "<!DOCTYPE app.linux>\nvar a: num = 10\nfor i in 1, 5, 1:\n\ta += i\n",
    ];
    for i in 0..600 {
        let base = seeds[i % seeds.len()];
        let mut chars: Vec<char> = base.chars().collect();
        let edits = 1 + (rng.next() as usize % 5);
        for _ in 0..edits {
            if chars.is_empty() { break; }
            let pos = (rng.next() as usize) % chars.len();
            match rng.next() % 3 {
                0 => { chars.remove(pos); }
                1 => {
                    let ins = rng.pick(&atoms);
                    for c in ins.chars().rev() { chars.insert(pos, c); }
                }
                _ => { chars[pos] = rng.pick(&atoms).chars().next().unwrap_or('?'); }
            }
        }
        cases.push(chars.into_iter().collect());
    }

    // 3. 250 random raw UTF-8/ASCII strings (no doctype guaranteed)
    for _ in 0..250 {
        let len = (rng.next() as usize) % 96;
        let mut s = String::with_capacity(len);
        for _ in 0..len {
            match rng.next() % 6 {
                0 => s.push('臻'),
                1 => s.push('\n'),
                2 => s.push('\t'),
                3 => s.push('"'),
                4 => s.push('{'),
                _ => {
                    let b = (rng.next() % 95 + 32) as u8;
                    s.push(b as char);
                }
            }
        }
        cases.push(s);
    }

    // 4. Pathological edge cases
    cases.push(String::new());
    cases.push("<!DOCTYPE app.windows>\n".to_string());
    cases.push(format!("<!DOCTYPE app.windows>\nvar x = {}1{}\n", "(".repeat(180), ")".repeat(180)));
    cases.push(format!("<!DOCTYPE app.windows>\n{}print(1){}\n", "if true {\n".repeat(40), "\n}".repeat(40)));
    cases.push(format!("<!DOCTYPE app.windows>\nvar s = \"{}\"\n", "a{".repeat(60)));
    cases.push("<!DOCTYPE app.windows>\n/* never closed comment with 臻 and {x}".to_string());
    cases.push("<!DOCTYPE app.windows>\nfunc f() { return ".to_string());
    cases.push("<!DOCTYPE app.windows>\nmatch x { 1 -> 2 -> 3".to_string());
    cases.push("<!DOCTYPE app.windows>\ntype A<T<U<V>>> { x: T }".to_string());
    cases.push("<!DOCTYPE app.windows>\nuse \"../../../nonexistent.bag\" as bad".to_string());
    cases.push("<!DOCTYPE web>\ninclude \"missing.bag\"\nbody:\n\tdiv \"ok\"".to_string());
    cases.push("<!DOCTYPE app.windows>\nvar huge = ".to_string() + &"1+".repeat(120) + "1\n");

    let total = cases.len();
    let handle = std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            for (idx, src) in cases.iter().enumerate() {
                let res = catch_unwind(AssertUnwindSafe(|| {
                    run_frontend_pipeline(src);
                }));
                if res.is_err() {
                    panic!("Compiler panicked on fuzz case #{idx}:\n---\n{src}\n---");
                }
            }
        })
        .expect("spawn fuzz thread");
    handle.join().expect("fuzz thread completed without panic or stack overflow");
    assert!(total >= 2000, "expected >= 2000 cases, got {total}");
}
