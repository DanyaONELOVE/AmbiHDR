fn main() {
    println!("cargo:rerun-if-changed=icon.ico");

    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("icon.ico");
        res.set("ProductName", "AmbiHDR");
        res.set("FileDescription", "AmbiHDR — Native Windows HDR Ambilight");
        if let Err(e) = res.compile() {
            eprintln!("winres error: {e}");
            std::process::exit(1);
        }
    }
}