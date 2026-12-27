fn main() {
    #[cfg(windows)]
    {
        let icon = "../../../assets/icon.ico";
        println!("cargo:rerun-if-changed={icon}");
        tauri_winres::WindowsResource::new()
            .set_icon(icon)
            .set("ProductName", "IndexTranslate Rust")
            .set("FileDescription", "IndexTranslate Rust")
            .set("OriginalFilename", "index-native.exe")
            .compile()
            .expect("embed IndexTranslate icon and version");
    }
}
