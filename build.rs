use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=graphics/logo.png");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let logo = image::open("graphics/logo.png")
        .expect("read QuickTagger logo")
        .resize(256, 256, image::imageops::FilterType::Lanczos3);
    logo.save(out.join("logo.png")).unwrap();
    #[cfg(windows)]
    {
        use image::codecs::ico::{IcoEncoder, IcoFrame};
        let icon = out.join("QuickTagger.ico");
        let frames = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256].map(|size| {
            let pixels = logo
                .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
                .to_rgba8();
            IcoFrame::as_png(&pixels, size, size, image::ExtendedColorType::Rgba8).unwrap()
        });
        IcoEncoder::new(std::fs::File::create(&icon).unwrap())
            .encode_images(&frames)
            .unwrap();
        winresource::WindowsResource::new()
            .set_icon(icon.to_str().unwrap())
            .compile()
            .unwrap();
    }
}
