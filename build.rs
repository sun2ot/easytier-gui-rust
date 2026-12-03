fn main() {
    println!("cargo:rerun-if-changed=upstream/easytier-gui/src-tauri/icons/icon.ico");
    #[cfg(windows)]
    {
        winresource::WindowsResource::new()
            .set_icon("upstream/easytier-gui/src-tauri/icons/icon.ico")
            .set("ProductName", "EasyTier Native GUI")
            .set("FileDescription", "EasyTier GUI · Rust")
            .set("LegalCopyright", "EasyTier contributors · LGPL-3.0-or-later")
            .compile()
            .expect("Cannot compile Windows application resources");
        let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap();
        let arch = match arch.as_str() { "x86_64" => "x86_64", "x86" => "i686", "aarch64" => "arm64", _ => return };
        let source = std::path::PathBuf::from("upstream/easytier/third_party").join(arch);
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let target = out.parent().unwrap().parent().unwrap().parent().unwrap();
        for name in ["wintun.dll", "Packet.dll", "WinDivert64.sys", "WinDivert32.sys"] {
            let path = source.join(name);
            if path.exists() {
                println!("cargo:rerun-if-changed={}", path.display());
                std::fs::copy(&path, target.join(name)).expect("Cannot copy EasyTier native runtime");
            }
        }
    }
}
