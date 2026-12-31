fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The program runs as administrator from a folder the user can write to:
    // load system libraries only from System32, not from next to the exe.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
}
