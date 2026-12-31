pub mod c99;
pub mod cranelift_jit;
pub mod cranelift_obj;
pub mod llvm_ir;
pub mod pe_linker;
pub mod web;

use crate::token::DocType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetPlatform {
    WindowsX64Msvc,
    LinuxX64Gnu,
}

impl TargetPlatform {
    pub fn from_doctype(dt: DocType) -> Self {
        match dt {
            DocType::AppLinux => TargetPlatform::LinuxX64Gnu,
            _ => TargetPlatform::WindowsX64Msvc,
        }
    }

    pub fn triple(&self) -> &'static str {
        match self {
            TargetPlatform::WindowsX64Msvc => "x86_64-pc-windows-msvc",
            TargetPlatform::LinuxX64Gnu => "x86_64-unknown-linux-gnu",
        }
    }
}
