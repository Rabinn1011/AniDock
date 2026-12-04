//! Build script: puts the dock's icon and this program's version info into
//! anidock-settings.exe (the dock's tools/exe_icon.rs, shared).

#[path = "../src/brand.rs"]
mod brand;
#[path = "../tools/exe_icon.rs"]
mod exe_icon;
// Shared with the dock; the build uses only part of it.
#[allow(dead_code)]
#[path = "../src/ui/logo.rs"]
mod logo;

fn main() {
    for file in [
        "build.rs",
        "../src/brand.rs",
        "../src/ui/logo.rs",
        "../tools/exe_icon.rs",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    let description = format!("{} Settings", brand::NAME);
    exe_icon::embed(&format!("{}.exe", brand::SETTINGS_EXE), &description);
}
