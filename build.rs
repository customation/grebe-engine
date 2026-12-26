//! Compiles Grebe's C and C++ into this binary, from the submodule in `grebe/`.
//!
//! The file list and the flags are Grebe's own Makefile's (`make native`). What
//! has to be the same is the arithmetic: every multiply and add a separate IEEE
//! operation (`-ffp-contract=off`), and Grebe's match equity table forced in
//! ahead of HedgeHog's. With those the native build gives the figures of the
//! WASM release that BackgammonDB publishes; src/engine_tests.rs checks it.
//!
//! Two files are ours. `native/grebe_position.cpp` takes the place of
//! `bgdb_engine.cpp`, which it includes. `native/windows/` holds what the
//! Windows C runtime lacks. Upstream's files are compiled as published.
//!
//! On Windows the compiler is clang-cl: Grebe's network pass is written in the
//! GCC and clang vector extensions, which cl.exe does not have.

use std::path::{Path, PathBuf};

const GREBE: &str = "grebe";
const NATIVE: &str = "native";
const CLANG_CL_ENV: &str = "CLANG_CL";
const CLANG_CL: &str = "clang-cl";
/// Where LLVM's Windows installer puts it; the installer does not touch PATH.
const CLANG_CL_INSTALLED: &str = r"C:\Program Files\LLVM\bin\clang-cl.exe";

/// The match equity table, force-included as the Makefile's MET does.
const MATCH_EQUITY_TABLE: &str = "src/met_kazaross_xg2.h";

const INCLUDE_DIRS: [&str; 6] = [
    "src",
    "vendor/hedgehog/src",
    "vendor/hedgehog",
    "vendor/hedgehog/lib",
    "vendor/hedgehog/hwy",
    "vendor/puretd/c_inference",
];

/// Compiled as C++, HedgeHog's two cube `.c` files included, as its own
/// Makefile does.
const CPP_SOURCES: [&str; 6] = [
    "vendor/hedgehog/src/backgammon.cpp",
    "vendor/hedgehog/src/cube/cube_decision.c",
    "vendor/hedgehog/src/cube/cubeful_equity.c",
    "src/eval_puretd.cpp",
    "src/bearoff_os.cpp",
    // Upstream's report of its struct layouts, for src/ffi.rs to check itself.
    "src/wasm_glue.cpp",
];
const C_SOURCES: [&str; 2] = ["vendor/puretd/c_inference/nn_eval.c", "src/outcome_rules.c"];
/// Apart, because on Windows it alone takes the aligned heap.
const SIMD_SOURCE: &str = "src/nn_simd.c";

fn clang_cl() -> PathBuf {
    println!("cargo:rerun-if-env-changed={CLANG_CL_ENV}");
    if let Some(path) = std::env::var_os(CLANG_CL_ENV) {
        return PathBuf::from(path);
    }
    let installed = Path::new(CLANG_CL_INSTALLED);
    if installed.exists() { installed.to_path_buf() } else { PathBuf::from(CLANG_CL) }
}

/// The Windows SDK and C runtime headers, where cc would have pointed cl.exe.
/// Naming another compiler switches that off, and clang-cl finds only some
/// installations by itself.
fn msvc_environment() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let target = std::env::var("TARGET").expect("cargo sets TARGET");
    let tool = cc::windows_registry::find_tool(&target, "cl.exe")
        .expect("the Visual Studio C++ build tools, whose headers clang-cl compiles against");
    tool.get_envs().map(|(name, value)| (name.to_os_string(), value.to_os_string())).collect()
}

fn build(grebe: &Path, msvc: bool, cpp: bool) -> cc::Build {
    let mut build = cc::Build::new();
    build.cpp(cpp).opt_level(3).warnings(false);
    let table = grebe.join(MATCH_EQUITY_TABLE);
    if msvc {
        build
            .compiler(clang_cl())
            .flag(format!("/FI{}", table.display()))
            .flag("/clang:-ffp-contract=off")
            .define("_CRT_SECURE_NO_WARNINGS", None)
            .include(Path::new(NATIVE).join("windows/include"));
        for (name, value) in msvc_environment() {
            build.env(name, value);
        }
        if cpp {
            build.flag("/TP").flag("/EHsc");
        }
    } else {
        build.flag("-include").flag(table.to_str().expect("a UTF-8 path")).flag("-ffp-contract=off");
    }
    if cpp {
        build.std("c++17");
    }
    for dir in INCLUDE_DIRS {
        build.include(grebe.join(dir));
    }
    build
}

fn main() {
    let grebe = PathBuf::from(GREBE);
    assert!(
        grebe.join("src/bgdb_engine.cpp").exists(),
        "Grebe's source is missing. It is a submodule: git submodule update --init"
    );
    println!("cargo:rerun-if-changed={GREBE}/src");
    println!("cargo:rerun-if-changed={GREBE}/vendor");
    println!("cargo:rerun-if-changed={NATIVE}");
    println!("cargo:rerun-if-changed=build.rs");

    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");

    let mut cpp = build(&grebe, msvc, true);
    for source in CPP_SOURCES {
        cpp.file(grebe.join(source));
    }
    cpp.file(Path::new(NATIVE).join("grebe_position.cpp"));
    cpp.compile("grebe_cpp");

    let mut c = build(&grebe, msvc, false);
    for source in C_SOURCES {
        c.file(grebe.join(source));
    }
    c.compile("grebe_c");

    let mut simd = build(&grebe, msvc, false);
    if msvc {
        simd.flag(format!("/FI{}", Path::new(NATIVE).join("windows/aligned_heap.h").display()));
    }
    simd.file(grebe.join(SIMD_SOURCE));
    simd.compile("grebe_simd");

    if msvc {
        // Paths go through the C runtime's narrow calls. With UTF-8 as the
        // process code page a user name in any script survives them.
        let manifest = std::fs::canonicalize(Path::new(NATIVE).join("windows/utf8.manifest"))
            .expect("native/windows/utf8.manifest");
        let manifest = manifest.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{manifest}");
    }
}
