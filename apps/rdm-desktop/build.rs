fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/app.ico");

        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico");
        res.set("ProductName", "RDM");
        res.set("FileDescription", "RDM - Rust Download Manager");
        res.set("LegalCopyright", "Copyright (c) RDM");
        res.compile().expect("failed to compile Windows resources");
    }
}
