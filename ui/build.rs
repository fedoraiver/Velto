use image::{
    ExtendedColorType,
    codecs::ico::{IcoEncoder, IcoFrame},
    imageops::{Lanczos3, resize},
};
use std::{env, error::Error, fs::File};

fn main() -> Result<(), Box<dyn Error>> {
    const SOURCE: &str = "../assets/velto-f-icon.png";
    println!("cargo:rerun-if-changed={SOURCE}");

    let out = env::var("OUT_DIR")?;
    let source = image::open(SOURCE)?.into_rgba8();
    let icon = resize(&source, 256, 256, Lanczos3);
    icon.save(format!("{out}/velto.png"))?;

    #[cfg(target_os = "macos")]
    if env::var("CARGO_CFG_TARGET_OS")? == "macos" {
        println!("cargo:rerun-if-changed=src/start_page/finder.m");
        cc::Build::new()
            .file("src/start_page/finder.m")
            .flag("-fobjc-arc")
            .compile("velto_finder");
        println!("cargo:rustc-link-lib=framework=AppKit");
    }

    if env::var("CARGO_CFG_TARGET_OS")? == "windows" {
        let mut frames = Vec::new();
        for size in [16, 20, 24, 32, 40, 48, 64, 128, 256] {
            let pixels = resize(&icon, size, size, Lanczos3);
            frames.push(IcoFrame::as_png(
                &pixels,
                size,
                size,
                ExtendedColorType::Rgba8,
            )?);
        }
        let path = format!("{out}/velto.ico");
        IcoEncoder::new(File::create(&path)?).encode_images(&frames)?;
        winresource::WindowsResource::new()
            .set_icon(&path)
            .compile()?;
    }
    Ok(())
}
