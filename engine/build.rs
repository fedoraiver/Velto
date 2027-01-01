fn main() {
    println!("cargo:rerun-if-changed=macos/Info.plist");
    if std::env::var_os("CARGO_CFG_TARGET_OS").as_deref() == Some("macos".as_ref()) {
        // A directly launched engine has no enclosing application bundle.
        let plist = concat!(env!("CARGO_MANIFEST_DIR"), "/macos/Info.plist");
        for arg in ["-sectcreate", "__TEXT", "__info_plist", plist] {
            println!("cargo:rustc-link-arg-bin=velto-engine=-Xlinker");
            println!("cargo:rustc-link-arg-bin=velto-engine={arg}");
        }
    }
}
