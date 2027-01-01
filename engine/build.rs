fn main() {
    println!("cargo:rerun-if-changed=macos/Info.plist");
    if std::env::var_os("CARGO_CFG_TARGET_OS").as_deref() == Some("macos".as_ref()) {
        #[cfg(target_os = "macos")]
        if std::env::var_os("CARGO_CFG_TARGET_ARCH").as_deref() == Some("aarch64".as_ref()) {
            // Keep AppKit ownership, Objective-C exceptions and autorelease pools
            // in the worker adapter. This needs no vendor SDK or plug-in at build time.
            const EDITOR: &str = "src/plugins/host/worker/cocoa.m";
            println!("cargo:rerun-if-changed={EDITOR}");
            cc::Build::new()
                .file(EDITOR)
                .flag("-fobjc-arc")
                .compile("velto_editor");
            println!("cargo:rustc-link-lib=framework=AppKit");
            println!("cargo:rustc-link-lib=framework=CoreGraphics");
        }
        // A directly launched engine has no enclosing application bundle.
        let plist = concat!(env!("CARGO_MANIFEST_DIR"), "/macos/Info.plist");
        for arg in ["-sectcreate", "__TEXT", "__info_plist", plist] {
            println!("cargo:rustc-link-arg-bin=velto-engine=-Xlinker");
            println!("cargo:rustc-link-arg-bin=velto-engine={arg}");
        }
    }
}
