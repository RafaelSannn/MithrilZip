fn main() {
    println!("cargo:rerun-if-changed=integration/windows/mithrilzip.rc");
    println!("cargo:rerun-if-changed=assets/mithrilzip.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var_os("CARGO_FEATURE_DESKTOP").is_some()
    {
        embed_resource::compile_for(
            "integration/windows/mithrilzip.rc",
            ["mithrilzip"],
            embed_resource::NONE,
        )
        .manifest_optional()
        .expect("Could not embed the MithrilZip Windows icon");
    }
}
