fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app_icon.ico");
        res.set("ProductName", "HACTECH Calendar");
        res.set("FileDescription", "Đồng bộ lịch học HACTECH lên iCloud Calendar");
        res.compile().expect("Failed to embed Windows icon resource");
    }
}
