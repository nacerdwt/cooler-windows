fn main() {
    slint_build::compile("ui/app.slint").expect("the .slint UI failed to compile");

    // Puts the Cooler Windows icon inside cooler-windows.exe (Explorer, taskbar, Alt+Tab).
    println!("cargo:rerun-if-changed=../../assets/app.rc");
    println!("cargo:rerun-if-changed=../../assets/cooler-windows.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("../../assets/app.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("could not embed the app icon");
    }
}
