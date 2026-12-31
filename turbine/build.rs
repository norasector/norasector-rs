fn main() {
    #[cfg(feature = "m1")]
    {
        assert_eq!(
            std::env::var("TARGET").unwrap(),
            "aarch64-apple-darwin",
            "the m1 feature requires Apple Silicon macOS"
        );
        println!("cargo:rerun-if-changed=m1/modem.S");
        println!("cargo:rerun-if-changed=m1/layout.h");
        println!("cargo:rerun-if-changed=m1/fec.S");
        let mut asm = cc::Build::new();
        asm.files(["m1/modem.S", "m1/fec.S"]);
        if cfg!(feature = "channelizer") {
            println!("cargo:rerun-if-changed=m1/channelizer.S");
            asm.define("CHANNELIZER", None).file("m1/channelizer.S");
        }
        if cfg!(feature = "m1-vocoder") {
            println!("cargo:rerun-if-changed=m1/harmonics.S");
            asm.file("m1/harmonics.S");
        }
        asm.compile("modem");
    }
    if cfg!(target_os = "macos") {
        println!("cargo:rustc-link-search=native=/opt/homebrew/lib");
        println!("cargo:rustc-link-search=native=/usr/local/lib");
    }
}
