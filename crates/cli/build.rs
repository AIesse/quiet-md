//! Compile the tiny Objective-C Vision bridge on macOS for `quiet ocr`. It
//! links only system frameworks (Vision, Foundation, AppKit), so nothing is
//! bundled and there is no extra crate dependency; on other platforms the CLI
//! falls back to an installed `tesseract` and this script does nothing.

fn main() {
    println!("cargo:rerun-if-changed=vendor/seal_vision.m");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") { return; }
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    let obj = format!("{out}/seal_vision.o");
    let lib = format!("{out}/libsealvision.a");
    let status = std::process::Command::new("clang")
        .args(["-fobjc-arc", "-framework", "Foundation", "-framework", "Vision", "-framework", "AppKit", "-c", "vendor/seal_vision.m", "-o", &obj])
        .status().expect("clang (Xcode Command Line Tools) is required to build `quiet ocr` on macOS");
    assert!(status.success(), "clang failed to compile the Vision bridge");
    let status = std::process::Command::new("ar").args(["rcs", &lib, &obj]).status().expect("ar");
    assert!(status.success(), "ar failed to create the Vision bridge library");
    println!("cargo:rustc-link-search=native={out}");
    println!("cargo:rustc-link-lib=static=sealvision");
    for fw in ["Foundation", "Vision", "AppKit"] { println!("cargo:rustc-link-arg=-framework"); println!("cargo:rustc-link-arg={fw}"); }
}
