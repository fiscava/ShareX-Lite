fn main() {
    println!("cargo:rustc-check-cfg=cfg(has_gtk4_layer_shell)");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rerun-if-env-changed=PKG_CONFIG_PATH");
        let has_layer_shell = std::process::Command::new("pkg-config")
            .args(["--exists", "gtk4-layer-shell-0"])
            .status()
            .is_ok_and(|s| s.success());
        if has_layer_shell {
            println!("cargo:rustc-cfg=has_gtk4_layer_shell");
            println!("cargo:rustc-link-lib=gtk4-layer-shell");
        }
    }
}
