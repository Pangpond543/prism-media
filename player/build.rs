// Embed the Prism logo + version info into the exe (Explorer, taskbar, shortcuts).
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icon.ico");
        r.set("ProductName", "Prism Player");
        r.set("FileDescription", "Prism Player");
        r.compile().expect("resource compile");
    }
}
