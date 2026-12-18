fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=app.rc");
        for kind in ["examples", "tests"] {
            println!("cargo:rustc-link-arg-{kind}=/MANIFEST:EMBED");
            println!(
                "cargo:rustc-link-arg-{kind}=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
            );
        }
        embed_resource::compile_for_examples("app.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
