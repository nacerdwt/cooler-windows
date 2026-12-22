// Puts the Cooler Windows icon inside cooler-engine.exe (used by the tray).
fn main() {
    println!("cargo:rerun-if-changed=../../assets/app.rc");
    println!("cargo:rerun-if-changed=../../assets/cooler-windows.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("../../assets/app.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("could not embed the app icon");
    }
}
