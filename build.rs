fn main() {
    println!("cargo:rerun-if-changed=assets/betelgeuse.ico");
    // Gives betelgeuse.exe its icon in Windows Explorer and the taskbar.
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/betelgeuse.ico")
        .compile()
        .expect("embed the Windows icon");
}
