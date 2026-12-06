use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=integration/windows/mithrilzip.rc");
    println!("cargo:rerun-if-changed=assets/mithrilzip.ico");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var_os("CARGO_FEATURE_DESKTOP").is_some()
    {
        let major: u16 = env::var("CARGO_PKG_VERSION_MAJOR")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let minor: u16 = env::var("CARGO_PKG_VERSION_MINOR")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let patch: u16 = env::var("CARGO_PKG_VERSION_PATCH")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let version_header = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set"))
            .join("mithrilzip-version.h");
        let header_contents = format!(
            "#define MITHRILZIP_VER_NUMERIC {major},{minor},{patch},0\n\
             #define MITHRILZIP_VER_STRING \"{major}.{minor}.{patch}.0\\0\"\n"
        );
        fs::write(&version_header, header_contents).expect("Could not write mithrilzip-version.h");
        let include_dir = version_header.parent().expect("OUT_DIR has parent");

        embed_resource::compile_for(
            "integration/windows/mithrilzip.rc",
            ["mithrilzip"],
            embed_resource::ParamsIncludeDirs([include_dir]),
        )
        .manifest_optional()
        .expect("Could not embed the MithrilZip Windows icon and version metadata");
    }
}
