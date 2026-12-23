fn main() {
    // The application icon and the visual-styles manifest, compiled once from
    // assets/app.rc. Copied first: GNU ld cannot read every non-ASCII path.
    let object = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.o");
    std::fs::copy("assets/app.o", &object).expect("copy application resources");
    println!("cargo:rustc-link-arg-bins={}", object.display());
    println!("cargo:rerun-if-changed=assets/app.o");
    println!("cargo:rerun-if-changed=build.rs");
}
