//! Windows : icône et informations de version intégrées à l'exécutable
//! (Explorateur, barre des tâches, raccourcis de l'installeur).
//! Depuis Linux, il faut `x86_64-w64-mingw32-windres` (MinGW).

fn main() {
    println!("cargo:rerun-if-changed=assets/lightmeter.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/lightmeter.ico")
        .set("ProductName", "LightMeter")
        .set("FileDescription", "LightMeter — spectre de la lumière ambiante")
        .set("LegalCopyright", "GPL-3.0-or-later");
    if let Err(e) = res.compile() {
        panic!("ressources Windows : {e}");
    }
}
