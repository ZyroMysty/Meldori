// Programmsymbol und Versionsangaben in die .exe einbetten (Windows-Explorer, Taskleiste).
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("icons/icon.ico");
        res.set("ProductName", "Meldori");
        res.set("FileDescription", "Meldori");
        res.set("CompanyName", "Meldori");
        res.set("LegalCopyright", "© 2026 Meldori");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Symbol nicht eingebettet: {e}");
        }
    }
    println!("cargo:rerun-if-env-changed=MELDORI_UPDATE_ENDPOINT");
    println!("cargo:rerun-if-env-changed=MELDORI_BUILD_IDENTIFIER");
}
