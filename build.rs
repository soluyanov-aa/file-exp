fn main() {
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=src/phone/frame.m");
        cc::Build::new()
            .file("src/phone/frame.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("phone_frame");
        for framework in ["AVFoundation", "CoreMedia", "CoreGraphics", "Foundation"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
