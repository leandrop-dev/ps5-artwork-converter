fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // intel_tex_2 ships C++ objects but does not link the C++ runtime on Linux.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=dylib=stdc++");
    }
}
