//! Embed the Windows icon at build time; other platforms package icons separately.
fn main() {
    println!("cargo:rerun-if-changed=assets/Atlas.ico");
    println!("cargo:rerun-if-changed=assets/Atlas.rc");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let output =
            std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("atlas-icon.res");
        let status = std::process::Command::new("rc.exe")
            .arg("/nologo").arg(format!("/fo{}", output.display()))
            .arg("assets/Atlas.rc").status()
            .expect("Windows builds require the Windows SDK resource compiler (rc.exe); use Developer PowerShell");
        assert!(status.success(), "Could not compile Atlas Windows icon");
        println!("cargo:rustc-link-arg-bins={}", output.display());
    }
}
