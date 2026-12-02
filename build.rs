use std::path::PathBuf;

fn main() {
    let include = PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo supplies CARGO_MANIFEST_DIR"),
    )
    .join("include");
    cc::Build::new()
        .file("csrc/plb_stats.c")
        .include(&include)
        .warnings(true)
        .extra_warnings(true)
        .compile("plantbench_stats");
    println!("cargo:include={}", include.display());
    println!("cargo:rerun-if-changed=csrc/plb_stats.c");
    println!("cargo:rerun-if-changed=include/plb_stats.h");
}
