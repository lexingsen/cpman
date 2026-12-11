fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/cpman.ico");
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(target_os = "windows")]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../assets/icons/cpman.ico");
        resource.set("ProductName", "CPMan");
        resource.set("FileDescription", "CPMan - API Client");
        resource.set("LegalCopyright", "Copyright (c) 2026 CPMan contributors");
        resource
            .compile()
            .expect("failed to embed the Windows application icon");
    }
}
