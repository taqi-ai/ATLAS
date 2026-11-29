fn main() {
    // Without this a changed icon can be ignored and the old one stays in the
    // program file.
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    tauri_build::build()
}
