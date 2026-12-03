//! Build script: puts the icon and version info into anidock.exe (tools/exe_icon.rs). Runs
//! before the dock is compiled, only when one of the files below changed.

#[path = "src/brand.rs"]
mod brand;
#[path = "tools/exe_icon.rs"]
mod exe_icon;
// Shared with the dock; the build uses only part of it.
#[allow(dead_code)]
#[path = "src/ui/logo.rs"]
mod logo;

fn main() {
    for file in [
        "build.rs",
        "src/brand.rs",
        "src/ui/logo.rs",
        "tools/exe_icon.rs",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    exe_icon::embed(&format!("{}.exe", brand::EXE), brand::NAME);
}
