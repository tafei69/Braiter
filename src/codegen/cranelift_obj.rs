use crate::ast::Program;
use crate::codegen::cranelift_jit::compile_program;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_object::{ObjectBuilder, ObjectModule};

pub fn emit_object(program: &Program) -> Result<Vec<u8>, String> {
    let mut flag_builder = settings::builder();
    flag_builder
        .set("opt_level", "speed")
        .map_err(|e| format!("Cranelift flag error: {e}"))?;
    flag_builder
        .set("enable_alias_analysis", "true")
        .map_err(|e| format!("Cranelift flag error: {e}"))?;
    flag_builder
        .set("is_pic", "false")
        .map_err(|e| format!("Cranelift flag error: {e}"))?;
    let isa_builder =
        cranelift_native::builder().map_err(|e| format!("Host ISA not supported: {e}"))?;
    let isa = isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(|e| format!("Failed to finish host ISA: {e}"))?;

    let obj_builder = ObjectBuilder::new(
        isa,
        "zheng_module".to_string(),
        cranelift_module::default_libcall_names(),
    )
    .map_err(|e| format!("Failed to create ObjectBuilder: {e}"))?;
    let mut module = ObjectModule::new(obj_builder);

    compile_program(&mut module, program, "main")?;

    let product = module.finish();
    product
        .emit()
        .map_err(|e| format!("Failed to emit native object file: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_and_check;

    #[test]
    fn emits_valid_coff_object_for_hello() {
        let src = r#"<!DOCTYPE app.windows>
print("你好，臻（Zheng）！")
for step in 1, 5, 1:
	print("執行步驟")
"#;
        let prog = parse_and_check(src).expect("parse & check ok");
        let bytes = emit_object(&prog).expect("emit object ok");
        assert!(bytes.len() > 64, "object too small: {}", bytes.len());
        // Windows x64 COFF magic: IMAGE_FILE_MACHINE_AMD64 (0x8664 little-endian)
        assert_eq!(bytes[0], 0x64);
        assert_eq!(bytes[1], 0x86);
    }

    #[test]
    fn emits_valid_coff_object_for_window_and_game() {
        let win_src = r#"<!DOCTYPE app.windows>
ext window
var count:num = 0
window "AOT GUI" (480 x 320):
	heading "Count: {count}"
	button "+1" -> {
		count += 1
	}
"#;
        let win_prog = parse_and_check(win_src).expect("parse win ok");
        let win_obj = emit_object(&win_prog).expect("emit win obj ok");
        assert!(win_obj.len() > 64);
        assert_eq!((win_obj[0], win_obj[1]), (0x64, 0x86));

        let game_src = r##"<!DOCTYPE app.windows>
ext game
stage "AOT Game" (640 x 480):
	var a:num = 0
	on update(dt):
		a += dt
	on draw:
		camera.lookAt(0, 2, -6, 0, 0, 0)
		draw.clear("#090d1a")
		draw.box(0, 0, 0, 1, 1, 1, 0, a, 0, "#38bdf8")
		draw.text(12, 12, "HUD", 1, "#ffffff")
"##;
        let game_prog = parse_and_check(game_src).expect("parse game ok");
        let game_obj = emit_object(&game_prog).expect("emit game obj ok");
        assert!(game_obj.len() > 64);
        assert_eq!((game_obj[0], game_obj[1]), (0x64, 0x86));
    }
}
